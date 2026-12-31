use crate::audio::AudioController;
use crate::companion::CompanionEngine;
use crate::hotkey::HotkeyController;
use crate::settings_proc::SettingsProcessManager;
use crate::tray::{TrayCommand, TrayController, TrayStateSnapshot};
use directories::ProjectDirs;
use petxcursor_core::blacklist::AutoPauseReason;
use petxcursor_core::config::{AppConfig, CursorMode, Language, PointerStyle};
use petxcursor_core::ipc::SettingsToMain;
use petxcursor_core::update::{
    reveal_in_file_manager, AvailableUpdate, DownloadedUpdate, UpdateCheckResult, UpdateEvent,
    UpdateWorker,
};
use petxcursor_pack::{builtin_pack, export_pack_template, load_pack};
use petxcursor_platform::{
    apply_app_icon_png, detect_system_language_is_zh, CursorController, ForegroundMonitor,
    InputSampler, PlatformLifecycleEvents, PlatformOverlay, TickControl,
};
#[cfg(target_os = "windows")]
use petxcursor_render::pixmap_to_straight_rgba;
use petxcursor_render::render_pack_app_icon_pixmap;
#[cfg(target_os = "macos")]
use petxcursor_render::render_studio_app_icon_png;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

const FULLSCREEN_FALLBACK_INTERVAL: Duration = Duration::from_millis(1000);
const UPDATE_STARTUP_DELAY: Duration = Duration::from_secs(15);
const UPDATE_POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);
const UPDATE_RETRY_DELAY: Duration = Duration::from_secs(2 * 60);
const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(target_os = "windows")]
const BLACKLIST_FALLBACK_INTERVAL: Duration = Duration::from_millis(500);
#[cfg(not(target_os = "windows"))]
const BLACKLIST_FALLBACK_INTERVAL: Duration = Duration::from_millis(2000);

fn needs_foreground_monitoring(
    config: &AppConfig,
    auto_paused_reason: Option<&AutoPauseReason>,
) -> bool {
    config.pause_on_fullscreen || !config.blacklist_apps.is_empty() || auto_paused_reason.is_some()
}

fn foreground_poll_interval(config: &AppConfig) -> Duration {
    if config.pause_on_fullscreen {
        FULLSCREEN_FALLBACK_INTERVAL
    } else {
        BLACKLIST_FALLBACK_INTERVAL
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TraySyncKey {
    active_pack_id: String,
    app_icon_pack_id: Option<String>,
    pointer_style: PointerStyle,
    cursor_mode: CursorMode,
    paused: bool,
    auto_paused_reason: Option<AutoPauseReason>,
    sound_enabled: bool,
    pause_hotkey: String,
    language: Language,
}

fn tray_sync_key(engine: &CompanionEngine) -> TraySyncKey {
    TraySyncKey {
        active_pack_id: engine.active_pack_id().to_string(),
        app_icon_pack_id: engine.config().app_icon_pack_id.clone(),
        pointer_style: engine.config().pointer_style,
        cursor_mode: engine.cursor_mode(),
        paused: engine.is_paused(),
        auto_paused_reason: engine.auto_paused_reason().cloned(),
        sound_enabled: engine.config().sound_enabled,
        pause_hotkey: engine.config().pause_hotkey.clone(),
        language: engine.config().language,
    }
}

/// Optional CLI overrides for launching the resident companion/replace runtime.
#[derive(Debug, Clone, Default)]
pub struct ResidentOptions {
    pub initial_pack_override: Option<String>,
    pub initial_mode_override: Option<CursorMode>,
    pub scale_override: Option<f32>,
}

pub fn default_logs_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join("Library/Logs/petxcursor");
    }

    ProjectDirs::from("io", "petxcursor", "petxcursor")
        .map(|d| d.data_local_dir().join("logs"))
        .unwrap_or_else(|| std::env::temp_dir().join("petxcursor-logs"))
}

fn append_log_entry(logs_dir: &Path, message: &str) {
    if fs::create_dir_all(logs_dir).is_err() {
        return;
    }
    let log_file = logs_dir.join("petxcursor.log");
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_file) {
        let _ = writeln!(file, "{message}");
    }
}

fn open_directory_in_file_manager(dir: &Path) {
    let _ = fs::create_dir_all(dir);
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(dir).spawn();
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer").arg(dir).spawn();
}

struct ResidentState<
    O: PlatformOverlay,
    O2: PlatformOverlay,
    S: InputSampler,
    C: CursorController,
    F: ForegroundMonitor,
> {
    overlay: O,
    cursor_overlay: O2,
    sampler: S,
    cursor_ctrl: C,
    foreground: F,
    engine: CompanionEngine,
    audio: AudioController,
    tray: TrayController,
    hotkey: HotkeyController,
    settings_proc: SettingsProcessManager,
    config_path: Option<PathBuf>,
    packs_dir: Option<PathBuf>,
    logs_dir: PathBuf,
    last_app_icon_pack_id: String,
    last_tick: Instant,
    last_foreground_poll: Instant,
    last_tray_key: Option<TraySyncKey>,
    update_worker: UpdateWorker,
    available_update: Option<AvailableUpdate>,
    downloaded_update: Option<DownloadedUpdate>,
    launched_at: Instant,
    last_update_check: Option<Instant>,
    update_retry_at: Option<Instant>,
    update_wake_check_at: Option<Instant>,
}

impl<
        O: PlatformOverlay,
        O2: PlatformOverlay,
        S: InputSampler,
        C: CursorController,
        F: ForegroundMonitor,
    > ResidentState<O, O2, S, C, F>
{
    fn step(&mut self, lifecycle: PlatformLifecycleEvents) -> TickControl {
        if lifecycle.display_changed {
            self.overlay.refresh_monitors();
            self.cursor_overlay.refresh_monitors();
            self.sampler.refresh_monitors();
            self.foreground.refresh_monitors();
        }
        if lifecycle.active_space_changed || lifecycle.did_wake || lifecycle.session_became_active {
            self.overlay.refresh_active_space();
            self.cursor_overlay.refresh_active_space();
            self.overlay.reassert_topmost();
            self.cursor_overlay.reassert_topmost();
        }
        if lifecycle.did_wake {
            self.update_wake_check_at = Some(Instant::now() + UPDATE_STARTUP_DELAY);
        }

        let now = Instant::now();
        let dt = now
            .saturating_duration_since(self.last_tick)
            .min(Duration::from_millis(250))
            .as_secs_f32()
            .max(1.0 / 240.0);
        self.last_tick = now;

        if lifecycle.any() {
            self.engine.apply_lifecycle_events_with_cursor_overlay(
                &lifecycle,
                &mut self.overlay,
                Some(&mut self.cursor_overlay),
                &mut self.cursor_ctrl,
            );
            if lifecycle.terminating {
                self.audio.release_now();
                self.settings_proc.shutdown();
                self.engine.shutdown_with_cursor_overlay(
                    &mut self.overlay,
                    Some(&mut self.cursor_overlay),
                    &mut self.cursor_ctrl,
                );
                self.save_config();
                return TickControl::exit();
            }
        }

        // 1. Poll global pause/show hotkey (also immediately restores system cursor when pausing).
        if self.hotkey.poll_triggered() {
            let next_paused = !self.engine.is_paused();
            if let Err(err) = self.engine.set_paused_with_cursor_overlay(
                next_paused,
                &mut self.overlay,
                Some(&mut self.cursor_overlay),
                &mut self.cursor_ctrl,
            ) {
                warn!(error = %err, "failed to toggle pause state from hotkey");
            } else {
                info!(
                    paused = next_paused,
                    cursor_mode = ?self.engine.cursor_mode(),
                    "toggled pet visibility via global hotkey"
                );
                self.sync_tray();
                self.sync_settings_subprocess();
            }
        }

        self.poll_update_worker();
        self.maybe_auto_check_updates(now);

        // 2. Poll tray menu actions (and tray double-click).
        for cmd in self.tray.poll_commands() {
            match cmd {
                TrayCommand::OpenSettings => {
                    let auto_reason = self.localized_auto_pause_reason();
                    match self.settings_proc.open_or_focus(
                        self.engine.config(),
                        self.engine.active_pack_id(),
                        self.engine.cursor_mode(),
                        self.engine.is_paused(),
                        auto_reason,
                    ) {
                        Ok(pid) => {
                            append_log_entry(
                                &self.logs_dir,
                                &format!("[info] settings window opened/focused (pid={pid})"),
                            );
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to open --settings subprocess");
                            append_log_entry(
                                &self.logs_dir,
                                &format!("[warn] failed to launch --settings subprocess: {err}"),
                            );
                        }
                    }
                }
                TrayCommand::SelectPointerStyle(style) => {
                    let actual = self.engine.set_pointer_style(style, &mut self.cursor_ctrl);
                    if style.is_custom() && actual != CursorMode::Replace {
                        let reason = self
                            .engine
                            .degraded_reason()
                            .unwrap_or("unsupported on this host");
                        warn!(
                            requested = ?style,
                            actual = ?actual,
                            reason = %reason,
                            "pointer style switch degraded safely back to System"
                        );
                        append_log_entry(
                            &self.logs_dir,
                            &format!(
                                "[warn] pointer style switch to {style:?} degraded to System: {reason}"
                            ),
                        );
                    } else {
                        info!(
                            pointer_style = ?self.engine.config().pointer_style,
                            cursor_mode = ?actual,
                            "switched pointer style via tray menu"
                        );
                        append_log_entry(
                            &self.logs_dir,
                            &format!(
                                "[info] switched pointer style -> {:?}",
                                self.engine.config().pointer_style
                            ),
                        );
                    }
                    self.sync_tray();
                    self.sync_settings_subprocess();
                    self.save_config();
                }
                TrayCommand::TogglePaused => {
                    let next_paused = !self.engine.is_paused();
                    if let Err(err) = self.engine.set_paused_with_cursor_overlay(
                        next_paused,
                        &mut self.overlay,
                        Some(&mut self.cursor_overlay),
                        &mut self.cursor_ctrl,
                    ) {
                        warn!(error = %err, "failed to toggle pause state from tray");
                    } else {
                        info!(paused = next_paused, "toggled pet visibility via tray menu");
                        self.sync_tray();
                        self.sync_settings_subprocess();
                    }
                }
                TrayCommand::ToggleSound => {
                    let next_sound = !self.engine.config().sound_enabled;
                    self.engine.set_sound_enabled(next_sound);
                    self.audio
                        .update_settings(next_sound, self.engine.config().sound_volume);
                    info!(
                        sound_enabled = next_sound,
                        "toggled interaction audio via tray menu"
                    );
                    self.sync_tray();
                    self.sync_settings_subprocess();
                    self.save_config();
                }
                TrayCommand::SelectPack(pack_id) => {
                    let actual = self.engine.select_pack(&pack_id, self.packs_dir.as_deref());
                    info!(pack_id = %actual, "switched active pet pack");
                    self.sync_app_icon_if_changed();
                    self.sync_tray();
                    self.sync_settings_subprocess();
                    self.save_config();
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[info] switched active pet pack -> {actual}"),
                    );
                }
                TrayCommand::SelectAppIcon(icon_pack_id) => {
                    let mut next = self.engine.config().clone();
                    next.app_icon_pack_id = icon_pack_id.clone();
                    next.sanitize();
                    let _ = self.engine.apply_config(
                        next,
                        self.packs_dir.as_deref(),
                        &mut self.cursor_ctrl,
                    );
                    self.sync_app_icon_if_changed();
                    self.sync_tray();
                    self.sync_settings_subprocess();
                    self.save_config();
                    info!(
                        app_icon = %self.engine.config().effective_app_icon_pack_id(),
                        "updated app icon from tray menu"
                    );
                }
                TrayCommand::ExportTemplate => {
                    self.export_active_template();
                }
                TrayCommand::OpenLogsDir => {
                    info!(dir = %self.logs_dir.display(), "opening logs directory");
                    open_directory_in_file_manager(&self.logs_dir);
                }
                TrayCommand::CheckUpdates => {
                    self.start_update_check(true);
                }
                TrayCommand::DownloadUpdate => {
                    self.start_update_download();
                }
                TrayCommand::OpenDownloadedUpdate => {
                    if let Some(downloaded) = &self.downloaded_update {
                        reveal_in_file_manager(&downloaded.path);
                    }
                }
                TrayCommand::Quit => {
                    info!(
                        frames_presented = self.engine.frames_presented(),
                        frames_skipped = self.engine.frames_skipped(),
                        pixmap_allocations = self.engine.compositor_reallocations(),
                        "quit requested from tray menu"
                    );
                    self.audio.release_now();
                    self.settings_proc.shutdown();
                    self.engine.shutdown_with_cursor_overlay(
                        &mut self.overlay,
                        Some(&mut self.cursor_overlay),
                        &mut self.cursor_ctrl,
                    );
                    self.save_config();
                    return TickControl::exit();
                }
            }
        }

        // 2.5. Poll live IPC messages from the on-demand `--settings` subprocess.
        let mut force_foreground_recheck =
            lifecycle.foreground_app_changed || lifecycle.active_space_changed;
        for msg in self.settings_proc.poll_messages() {
            match msg {
                SettingsToMain::ApplyConfig { config, persist } => {
                    let prev_hotkey = self.engine.config().pause_hotkey.clone();
                    let prev_language = self.engine.config().language;
                    let next_hotkey = config.pause_hotkey.clone();
                    let next_language = config.language;
                    let next_sound_enabled = config.sound_enabled;
                    let next_sound_volume = config.sound_volume;

                    let degraded = self.engine.apply_config(
                        config,
                        self.packs_dir.as_deref(),
                        &mut self.cursor_ctrl,
                    );
                    self.audio
                        .update_settings(next_sound_enabled, next_sound_volume);
                    force_foreground_recheck = true;

                    if prev_hotkey != next_hotkey {
                        self.hotkey = HotkeyController::register(&next_hotkey);
                    }
                    if prev_hotkey != next_hotkey || prev_language != next_language {
                        self.refresh_tray_menu();
                    }
                    if self.engine.config().auto_check_updates {
                        self.maybe_auto_check_updates(Instant::now());
                    }
                    self.sync_app_icon_if_changed();
                    if degraded {
                        let reason = self
                            .engine
                            .degraded_reason()
                            .unwrap_or("cursor hiding unsupported");
                        warn!(reason = %reason, "settings requested Replace mode but host degraded to Companion");
                        self.sync_settings_subprocess();
                    }
                    self.sync_tray();
                    if persist || degraded {
                        self.save_config();
                    }
                }
                SettingsToMain::ReloadPacks { select } => {
                    if let Some(pack_id) = select {
                        let actual = self.engine.select_pack(&pack_id, self.packs_dir.as_deref());
                        info!(pack_id = %actual, "reloaded packs and activated imported pack");
                    }
                    self.last_app_icon_pack_id.clear();
                    self.sync_app_icon_if_changed();
                    self.refresh_tray_menu();
                    self.save_config();
                }
                SettingsToMain::PreviewAction { action } => {
                    self.engine.trigger_preview_action(action);
                }
                SettingsToMain::TestSound { action } => {
                    self.audio
                        .audition_action(action, self.engine.active_pack());
                }
                SettingsToMain::Closing => {
                    info!("received Closing IPC from --settings subprocess");
                    append_log_entry(
                        &self.logs_dir,
                        "[info] --settings subprocess closed cleanly; UI memory reclaimed",
                    );
                }
            }
        }

        // 2.75. Poll foreground application & fullscreen state for blacklist/fullscreen auto-pause.
        let need_foreground =
            needs_foreground_monitoring(self.engine.config(), self.engine.auto_paused_reason());
        if need_foreground {
            let interval = foreground_poll_interval(self.engine.config());
            if force_foreground_recheck
                || now.saturating_duration_since(self.last_foreground_poll) >= interval
            {
                self.last_foreground_poll = now;
                let check_fullscreen = self.engine.config().pause_on_fullscreen;
                let fg = self
                    .foreground
                    .poll_foreground_with_options(check_fullscreen);
                if self.engine.update_foreground_app_with_cursor_overlay(
                    &fg,
                    &mut self.overlay,
                    Some(&mut self.cursor_overlay),
                    &mut self.cursor_ctrl,
                ) {
                    if let Some(reason) = self.engine.auto_paused_reason() {
                        info!(
                            reason = ?reason,
                            app = %fg.display_label(),
                            bundle_id = ?fg.bundle_id,
                            fullscreen = fg.is_fullscreen,
                            "auto-paused pet overlay and restored native cursor"
                        );
                        append_log_entry(
                            &self.logs_dir,
                            &format!(
                                "[info] auto-paused: {reason:?} (app={})",
                                fg.display_label()
                            ),
                        );
                    } else {
                        info!(
                            app = %fg.display_label(),
                            "resumed pet overlay after leaving auto-paused app"
                        );
                        append_log_entry(
                            &self.logs_dir,
                            &format!(
                                "[info] resumed after leaving auto-paused app (focus={})",
                                fg.display_label()
                            ),
                        );
                    }
                    self.sync_tray();
                    self.sync_settings_subprocess();
                }
            }
        }

        // 3. Sample global input and drive simulation + tight overlay frame.
        let input = self.sampler.sample();
        let screen = self.sampler.screen_at(input.cursor_pos);
        let (desk_min, desk_max) = self.sampler.virtual_desktop_bounds();
        self.engine.set_desktop_bounds(desk_min, desk_max);
        let cursor_in_bounds = self.sampler.is_point_on_screen(input.cursor_pos);

        match self.engine.tick_with_cursor_overlay(
            input,
            screen,
            cursor_in_bounds,
            dt,
            &mut self.overlay,
            Some(&mut self.cursor_overlay),
            &mut self.cursor_ctrl,
        ) {
            Ok(outcome) => {
                let pack = self.engine.active_pack();
                if let Some(loud) = outcome.meow_loud {
                    self.audio.play_meow(loud, pack);
                }
                if outcome.grab_started {
                    self.audio.play_named_cue(crate::audio::SoundCue::Rub, pack);
                }
                if outcome.grab_dropped {
                    self.audio
                        .play_named_cue(crate::audio::SoundCue::Drop, pack);
                }
                if let Some(sound_action) = outcome.triggered_sound_action {
                    if sound_action != petxcursor_core::state_machine::PetAction::Meow
                        && sound_action != petxcursor_core::state_machine::PetAction::Drag
                    {
                        self.audio.play_for_action(sound_action, pack);
                    }
                }
                self.audio.sync_loops(
                    outcome.purr_loop,
                    outcome.roll_loop,
                    outcome.sleep_loop,
                    pack,
                );
                if outcome.mode_degraded {
                    let reason = self
                        .engine
                        .degraded_reason()
                        .unwrap_or("cursor hiding lost");
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[warn] Replace mode degraded to Companion: {reason}"),
                    );
                    self.sync_tray();
                    self.sync_settings_subprocess();
                    self.save_config();
                }
                TickControl::continue_after(outcome.next_interval_ms)
            }
            Err(err) => {
                error!(error = %err, "companion tick error");
                TickControl::continue_after(50)
            }
        }
    }

    fn tray_snapshot(&self) -> TrayStateSnapshot<'_> {
        TrayStateSnapshot {
            active_pack_id: self.engine.active_pack_id(),
            app_icon_pack_id: self.engine.config().app_icon_pack_id.as_deref(),
            pointer_style: self.engine.config().pointer_style,
            cursor_mode: self.engine.cursor_mode(),
            paused: self.engine.is_paused(),
            auto_paused_reason: self.engine.auto_paused_reason(),
            sound_enabled: self.engine.config().sound_enabled,
            hotkey_label: self.hotkey.label(),
            language: self.engine.config().language,
            update_available_version: self
                .available_update
                .as_ref()
                .map(|update| update.version.as_str()),
            update_busy: self.update_worker.is_busy(),
            update_downloaded: self.downloaded_update.is_some(),
        }
    }

    fn localized_auto_pause_reason(&self) -> Option<String> {
        let lang = self
            .engine
            .config()
            .language
            .resolve_with_system(detect_system_language_is_zh());
        self.engine
            .auto_paused_reason()
            .map(|r| r.format_localized(lang.is_zh()))
    }

    fn sync_tray(&mut self) {
        let key = tray_sync_key(&self.engine);
        if self.last_tray_key.as_ref() == Some(&key) {
            return;
        }
        let snap = self.tray_snapshot();
        self.tray.sync_state(&snap);
        self.last_tray_key = Some(key);
    }

    fn refresh_tray_menu(&mut self) {
        let key = tray_sync_key(&self.engine);
        let snap = TrayStateSnapshot {
            active_pack_id: self.engine.active_pack_id(),
            app_icon_pack_id: self.engine.config().app_icon_pack_id.as_deref(),
            pointer_style: self.engine.config().pointer_style,
            cursor_mode: self.engine.cursor_mode(),
            paused: self.engine.is_paused(),
            auto_paused_reason: self.engine.auto_paused_reason(),
            sound_enabled: self.engine.config().sound_enabled,
            hotkey_label: self.hotkey.label(),
            language: self.engine.config().language,
            update_available_version: self
                .available_update
                .as_ref()
                .map(|update| update.version.as_str()),
            update_busy: self.update_worker.is_busy(),
            update_downloaded: self.downloaded_update.is_some(),
        };
        match self.tray.refresh_menu(&snap, self.packs_dir.as_deref()) {
            Ok(()) => self.last_tray_key = Some(key),
            Err(err) => warn!(error = %err, "failed to refresh tray menu"),
        }
    }

    fn sync_app_icon_if_changed(&mut self) {
        let desired = self
            .engine
            .config()
            .effective_app_icon_pack_id()
            .to_string();
        if desired == self.last_app_icon_pack_id {
            return;
        }
        apply_resident_app_icon(
            &desired,
            self.engine.active_pack(),
            self.packs_dir.as_deref(),
            &self.tray,
        );
        self.last_app_icon_pack_id = desired;
    }

    fn sync_settings_subprocess(&mut self) {
        let auto_reason = self.localized_auto_pause_reason();
        self.settings_proc.send_sync(
            self.engine.config(),
            self.engine.active_pack_id(),
            self.engine.cursor_mode(),
            self.engine.is_paused(),
            auto_reason,
        );
    }

    fn export_active_template(&self) {
        let pack_id = self.engine.active_pack_id().to_string();
        let base_dir = self
            .packs_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("petxcursor-packs"));
        let dest = base_dir.join(format!("template-{pack_id}"));
        match export_pack_template(&pack_id, &dest) {
            Ok(exported) => {
                info!(
                    dest = %exported.root_dir.display(),
                    pack_id = %pack_id,
                    "exported editable PetPack v1 template"
                );
                append_log_entry(
                    &self.logs_dir,
                    &format!(
                        "[info] exported template '{pack_id}' to {}",
                        exported.root_dir.display()
                    ),
                );
                open_directory_in_file_manager(&exported.root_dir);
            }
            Err(err) => {
                warn!(error = %err, pack_id = %pack_id, "failed to export template");
            }
        }
    }

    fn updates_dir(&self) -> PathBuf {
        AppConfig::default_updates_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("petxcursor-updates"))
    }

    fn start_update_check(&mut self, manual: bool) {
        if self.update_worker.start_check(CURRENT_APP_VERSION) {
            info!(manual, "checking GitHub Releases for petxcursor updates");
            append_log_entry(
                &self.logs_dir,
                "[info] checking GitHub Releases for updates",
            );
            self.refresh_tray_menu();
        } else if manual {
            info!("update check already in progress");
        }
    }

    fn start_update_download(&mut self) {
        let Some(update) = self.available_update.clone() else {
            warn!("download requested but no update is available");
            return;
        };
        let dest_dir = self.updates_dir();
        if self
            .update_worker
            .start_download(CURRENT_APP_VERSION, dest_dir)
        {
            info!(
                version = %update.version,
                asset = %update.asset_name,
                "rechecking GitHub Releases and downloading petxcursor update"
            );
            append_log_entry(
                &self.logs_dir,
                &format!("[info] downloading update v{}", update.version),
            );
            self.refresh_tray_menu();
        }
    }

    fn poll_update_worker(&mut self) {
        let events = self.update_worker.poll();
        if events.is_empty() {
            return;
        }
        for event in events {
            match event {
                UpdateEvent::Check(Ok(UpdateCheckResult::UpToDate { latest_version })) => {
                    self.available_update = None;
                    self.last_update_check = Some(Instant::now());
                    self.update_retry_at = None;
                    info!(latest_version = %latest_version, "petxcursor is up to date");
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[info] update check: already on latest ({latest_version})"),
                    );
                }
                UpdateEvent::Check(Ok(UpdateCheckResult::Available(update))) => {
                    info!(
                        version = %update.version,
                        asset = %update.asset_name,
                        "GitHub Release update available"
                    );
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[info] update available: v{}", update.version),
                    );
                    self.available_update = Some(update);
                    self.last_update_check = Some(Instant::now());
                    self.update_retry_at = None;
                }
                UpdateEvent::Check(Ok(UpdateCheckResult::NoPlatformAsset {
                    latest_version,
                    html_url,
                })) => {
                    self.available_update = None;
                    self.last_update_check = Some(Instant::now());
                    self.update_retry_at = None;
                    warn!(
                        latest_version = %latest_version,
                        html_url = %html_url,
                        "newer release found but no archive matches this platform"
                    );
                    append_log_entry(
                        &self.logs_dir,
                        &format!(
                            "[warn] update v{latest_version} has no archive for this platform"
                        ),
                    );
                }
                UpdateEvent::Check(Err(err)) => {
                    self.last_update_check = Some(Instant::now());
                    self.update_retry_at = Some(Instant::now() + UPDATE_RETRY_DELAY);
                    warn!(error = %err, "failed to check GitHub Releases");
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[warn] update check failed: {err}"),
                    );
                }
                UpdateEvent::Download(Ok(downloaded)) => {
                    info!(
                        version = %downloaded.version,
                        path = %downloaded.path.display(),
                        "downloaded and verified petxcursor update"
                    );
                    append_log_entry(
                        &self.logs_dir,
                        &format!(
                            "[info] downloaded update v{} to {}",
                            downloaded.version,
                            downloaded.path.display()
                        ),
                    );
                    reveal_in_file_manager(&downloaded.path);
                    self.downloaded_update = Some(downloaded);
                }
                UpdateEvent::Download(Err(err)) => {
                    warn!(error = %err, "failed to download petxcursor update");
                    append_log_entry(
                        &self.logs_dir,
                        &format!("[warn] update download failed: {err}"),
                    );
                }
            }
        }
        self.refresh_tray_menu();
    }

    fn maybe_auto_check_updates(&mut self, now: Instant) {
        if !self.engine.config().auto_check_updates || self.update_worker.is_busy() {
            return;
        }
        if now.saturating_duration_since(self.launched_at) < UPDATE_STARTUP_DELAY {
            return;
        }
        if let Some(wake_at) = self.update_wake_check_at {
            if now >= wake_at {
                self.update_wake_check_at = None;
                self.start_update_check(false);
                return;
            }
        }
        if let Some(retry_at) = self.update_retry_at {
            if now >= retry_at {
                self.update_retry_at = None;
                self.start_update_check(false);
                return;
            }
        }
        let due = match self.last_update_check {
            None => true,
            Some(last) => now.saturating_duration_since(last) >= UPDATE_POLL_INTERVAL,
        };
        if due {
            self.start_update_check(false);
        }
    }

    fn save_config(&self) {
        if let Some(path) = &self.config_path {
            if let Err(err) = self.engine.config().save_atomic(path) {
                warn!(path = %path.display(), error = %err, "failed to save config.toml");
            }
        }
    }
}

fn load_config(opts: &ResidentOptions) -> (AppConfig, Option<PathBuf>, Option<PathBuf>) {
    let config_path = AppConfig::default_config_path();
    let packs_dir = AppConfig::default_packs_dir();
    let mut config = config_path
        .as_deref()
        .and_then(|p| match AppConfig::load_from_path(p) {
            Ok(c) => Some(c),
            Err(err) => {
                warn!(path = %p.display(), error = %err, "failed to load config.toml, using defaults");
                None
            }
        })
        .unwrap_or_default();

    if let Some(pack_id) = &opts.initial_pack_override {
        config.active_pack_id = pack_id.clone();
    }
    if let Some(mode) = opts.initial_mode_override {
        config.pointer_style = match mode {
            CursorMode::Companion => PointerStyle::System,
            CursorMode::Replace if !config.pointer_style.is_custom() => PointerStyle::SoftDot,
            CursorMode::Replace => config.pointer_style,
        };
    }
    if let Some(scale) = opts.scale_override {
        config.scale = scale;
    }
    config.sanitize();
    (config, config_path, packs_dir)
}

#[cfg(target_os = "macos")]
pub fn run_resident(opts: ResidentOptions) -> Result<(), String> {
    use petxcursor_platform::macos::{
        init_accessory_app, run_event_loop, MacCursorController, MacForegroundMonitor,
        MacInputSampler, MacLifecycleMonitor, MacOverlay,
    };

    let (mtm, app) = init_accessory_app().map_err(|e| e.to_string())?;
    let (config, config_path, packs_dir) = load_config(&opts);
    let logs_dir = default_logs_dir();

    let mut overlay = MacOverlay::new(mtm).map_err(|e| e.to_string())?;
    overlay.show().map_err(|e| e.to_string())?;
    let mut cursor_overlay = MacOverlay::new_cursor_overlay(mtm).map_err(|e| e.to_string())?;
    let mut sampler = MacInputSampler::new(mtm);
    let initial_input = sampler.sample();
    let mut cursor_ctrl = MacCursorController::new();
    let mut foreground = MacForegroundMonitor::new(mtm);
    let lifecycle = MacLifecycleMonitor::new();

    let hotkey = HotkeyController::register(&config.pause_hotkey);
    let audio = AudioController::new(config.sound_enabled, config.sound_volume);
    let mut engine = CompanionEngine::new(config, packs_dir.as_deref(), initial_input.cursor_pos);
    let initial_style = engine.config().pointer_style;
    if initial_style.is_custom() {
        let actual = engine.set_pointer_style(initial_style, &mut cursor_ctrl);
        if actual != CursorMode::Replace {
            warn!("persisted custom pointer style degraded to System on startup");
        }
    }

    // Evaluate initial foreground app immediately only when a pause policy needs it.
    let check_fullscreen = engine.config().pause_on_fullscreen;
    if check_fullscreen || !engine.config().blacklist_apps.is_empty() {
        let initial_fg = foreground.poll_foreground_with_options(check_fullscreen);
        engine.update_foreground_app_with_cursor_overlay(
            &initial_fg,
            &mut overlay,
            Some(&mut cursor_overlay),
            &mut cursor_ctrl,
        );
    }

    let initial_tray_state = TrayStateSnapshot {
        active_pack_id: engine.active_pack_id(),
        app_icon_pack_id: engine.config().app_icon_pack_id.as_deref(),
        pointer_style: engine.config().pointer_style,
        cursor_mode: engine.cursor_mode(),
        paused: engine.is_paused(),
        auto_paused_reason: engine.auto_paused_reason(),
        sound_enabled: engine.config().sound_enabled,
        hotkey_label: hotkey.label(),
        language: engine.config().language,
        update_available_version: None,
        update_busy: false,
        update_downloaded: false,
    };
    let tray = TrayController::new(&initial_tray_state, packs_dir.as_deref())?;
    let initial_app_icon_pack_id = engine.config().effective_app_icon_pack_id().to_string();
    apply_resident_app_icon(
        &initial_app_icon_pack_id,
        engine.active_pack(),
        packs_dir.as_deref(),
        &tray,
    );

    info!(
        pack = %engine.active_pack_id(),
        cursor_mode = ?engine.cursor_mode(),
        supports_hide = cursor_ctrl.supports_hide(),
        sound_enabled = engine.config().sound_enabled,
        blacklist_count = engine.config().blacklist_apps.len(),
        pause_on_fullscreen = engine.config().pause_on_fullscreen,
        hotkey = %hotkey.label(),
        logs = %logs_dir.display(),
        "petxcursor macOS runtime started (Accessory menu bar mode)"
    );
    append_log_entry(
        &logs_dir,
        &format!(
            "[info] petxcursor started on macOS (pack={}, mode={:?}, sound={}, blacklist={}, hotkey={})",
            engine.active_pack_id(),
            engine.cursor_mode(),
            engine.config().sound_enabled,
            engine.config().blacklist_apps.len(),
            hotkey.label()
        ),
    );

    let now = Instant::now();
    let initial_tray_key = tray_sync_key(&engine);
    let mut state = ResidentState {
        overlay,
        cursor_overlay,
        sampler,
        cursor_ctrl,
        foreground,
        engine,
        audio,
        tray,
        hotkey,
        settings_proc: SettingsProcessManager::new(),
        config_path,
        packs_dir,
        logs_dir,
        last_app_icon_pack_id: initial_app_icon_pack_id,
        last_tick: now,
        last_foreground_poll: now,
        last_tray_key: Some(initial_tray_key),
        update_worker: UpdateWorker::new(),
        available_update: None,
        downloaded_update: None,
        launched_at: now,
        last_update_check: None,
        update_retry_at: None,
        update_wake_check_at: None,
    };

    run_event_loop(&app, 16, move || {
        let events = lifecycle.take_events();
        state.step(events)
    })
    .map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
pub fn run_resident(opts: ResidentOptions) -> Result<(), String> {
    use petxcursor_platform::windows::{
        enable_per_monitor_dpi_v2, run_event_loop, WindowsCursorController,
        WindowsForegroundMonitor, WindowsInputSampler, WindowsOverlay,
    };

    enable_per_monitor_dpi_v2();
    let (config, config_path, packs_dir) = load_config(&opts);
    let logs_dir = default_logs_dir();

    let mut overlay = WindowsOverlay::new().map_err(|e| e.to_string())?;
    overlay.show().map_err(|e| e.to_string())?;
    let mut cursor_overlay = WindowsOverlay::new_cursor_overlay().map_err(|e| e.to_string())?;
    let mut sampler = WindowsInputSampler::new();
    let initial_input = sampler.sample();
    let mut cursor_ctrl = WindowsCursorController::new();
    let mut foreground = WindowsForegroundMonitor::new();

    let hotkey = HotkeyController::register(&config.pause_hotkey);
    let audio = AudioController::new(config.sound_enabled, config.sound_volume);
    let mut engine = CompanionEngine::new(config, packs_dir.as_deref(), initial_input.cursor_pos);
    let initial_style = engine.config().pointer_style;
    if initial_style.is_custom() {
        let actual = engine.set_pointer_style(initial_style, &mut cursor_ctrl);
        if actual != CursorMode::Replace {
            warn!("persisted custom pointer style degraded to System on startup");
        }
    }

    let check_fullscreen = engine.config().pause_on_fullscreen;
    if check_fullscreen || !engine.config().blacklist_apps.is_empty() {
        let initial_fg = foreground.poll_foreground_with_options(check_fullscreen);
        engine.update_foreground_app_with_cursor_overlay(
            &initial_fg,
            &mut overlay,
            Some(&mut cursor_overlay),
            &mut cursor_ctrl,
        );
    }

    let initial_tray_state = TrayStateSnapshot {
        active_pack_id: engine.active_pack_id(),
        app_icon_pack_id: engine.config().app_icon_pack_id.as_deref(),
        pointer_style: engine.config().pointer_style,
        cursor_mode: engine.cursor_mode(),
        paused: engine.is_paused(),
        auto_paused_reason: engine.auto_paused_reason(),
        sound_enabled: engine.config().sound_enabled,
        hotkey_label: hotkey.label(),
        language: engine.config().language,
        update_available_version: None,
        update_busy: false,
        update_downloaded: false,
    };
    let tray = TrayController::new(&initial_tray_state, packs_dir.as_deref())?;
    let initial_app_icon_pack_id = engine.config().effective_app_icon_pack_id().to_string();
    apply_resident_app_icon(
        &initial_app_icon_pack_id,
        engine.active_pack(),
        packs_dir.as_deref(),
        &tray,
    );

    info!(
        pack = %engine.active_pack_id(),
        cursor_mode = ?engine.cursor_mode(),
        sound_enabled = engine.config().sound_enabled,
        blacklist_count = engine.config().blacklist_apps.len(),
        pause_on_fullscreen = engine.config().pause_on_fullscreen,
        hotkey = %hotkey.label(),
        logs = %logs_dir.display(),
        "petxcursor Windows runtime started (LayeredWindow + Per-Monitor DPI V2 + Watchdog)"
    );
    append_log_entry(
        &logs_dir,
        &format!(
            "[info] petxcursor started on Windows (pack={}, mode={:?}, sound={}, blacklist={}, hotkey={})",
            engine.active_pack_id(),
            engine.cursor_mode(),
            engine.config().sound_enabled,
            engine.config().blacklist_apps.len(),
            hotkey.label()
        ),
    );

    let now = Instant::now();
    let initial_tray_key = tray_sync_key(&engine);
    let mut state = ResidentState {
        overlay,
        cursor_overlay,
        sampler,
        cursor_ctrl,
        foreground,
        engine,
        audio,
        tray,
        hotkey,
        settings_proc: SettingsProcessManager::new(),
        config_path,
        packs_dir,
        logs_dir,
        last_app_icon_pack_id: initial_app_icon_pack_id,
        last_tick: now,
        last_foreground_poll: now,
        last_tray_key: Some(initial_tray_key),
        update_worker: UpdateWorker::new(),
        available_update: None,
        downloaded_update: None,
        launched_at: now,
        last_update_check: None,
        update_retry_at: None,
        update_wake_check_at: None,
    };

    run_event_loop(16, move |events| state.step(events)).map_err(|e| e.to_string())
}

fn load_pack_for_app_icon(
    pack_id: &str,
    active_pack: Option<&petxcursor_pack::LoadedPetPack>,
    packs_dir: Option<&Path>,
) -> Option<petxcursor_pack::LoadedPetPack> {
    if let Some(active) = active_pack {
        if active.id() == pack_id {
            return Some(active.clone());
        }
    }
    if let Some(p) = builtin_pack(pack_id) {
        return Some(p);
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

fn apply_resident_app_icon(
    pack_id: &str,
    active_pack: Option<&petxcursor_pack::LoadedPetPack>,
    packs_dir: Option<&Path>,
    tray: &TrayController,
) {
    #[cfg(target_os = "macos")]
    {
        let _ = tray;
        let png = render_studio_app_icon_png(pack_id, 256).or_else(|| {
            load_pack_for_app_icon(pack_id, active_pack, packs_dir)
                .and_then(|p| render_pack_app_icon_pixmap(&p, 256)?.encode_png().ok())
        });
        if let Some(bytes) = png {
            if let Err(err) = apply_app_icon_png(&bytes) {
                warn!(pack_id = %pack_id, error = %err, "failed to apply macOS app icon");
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = apply_app_icon_png;
        let pm = load_pack_for_app_icon(pack_id, active_pack, packs_dir)
            .and_then(|p| render_pack_app_icon_pixmap(&p, 64));
        if let Some(pm) = pm {
            let rgba = pixmap_to_straight_rgba(&pm);
            if let Err(err) = tray.set_custom_icon_rgba(rgba, pm.width(), pm.height()) {
                warn!(pack_id = %pack_id, error = %err, "failed to apply Windows tray icon");
            }
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (pack_id, active_pack, packs_dir, tray);
        let _ = (render_pack_app_icon_pixmap, apply_app_icon_png);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreground_polling_is_disabled_without_policies_and_uses_adaptive_fallbacks() {
        let mut config = AppConfig {
            pause_on_fullscreen: false,
            blacklist_apps: Vec::new(),
            ..Default::default()
        };
        assert!(!needs_foreground_monitoring(&config, None));

        let reason = AutoPauseReason::FullscreenApp("Game".to_string());
        assert!(needs_foreground_monitoring(&config, Some(&reason)));

        config.blacklist_apps.push("Blender".to_string());
        assert!(needs_foreground_monitoring(&config, None));
        assert_eq!(
            foreground_poll_interval(&config),
            BLACKLIST_FALLBACK_INTERVAL
        );

        config.pause_on_fullscreen = true;
        assert_eq!(
            foreground_poll_interval(&config),
            FULLSCREEN_FALLBACK_INTERVAL
        );
    }
}
