use petxcursor_core::config::AppConfig;
use petxcursor_core::ipc::{read_message, write_message, MainToSettings, SettingsToMain};
use std::io::{self, BufReader, IsTerminal};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, warn};

/// Minimum interval between live config IPC syncs while dragging sliders.
pub const CONFIG_SYNC_THROTTLE: Duration = Duration::from_millis(50);

/// Auto-detects whether `--settings` was spawned with piped stdin/stdout IPC by the resident process.
pub fn detect_piped_ipc_mode() -> bool {
    if let Ok(val) = std::env::var("PETXCURSOR_SETTINGS_IPC") {
        return val == "1" || val.eq_ignore_ascii_case("true");
    }
    !io::stdin().is_terminal() && !io::stdout().is_terminal()
}

/// Bidirectional JSON-Lines IPC client for the `--settings` subprocess.
pub struct SettingsIpcBridge {
    enabled: bool,
    rx: Option<Receiver<MainToSettings>>,
    pending_config: Option<AppConfig>,
    pending_persist: bool,
    last_sent: Option<Instant>,
    closing_sent: bool,
}

impl SettingsIpcBridge {
    pub fn start(enabled: bool, ctx: egui::Context) -> Self {
        let rx = if enabled {
            let (tx, rx) = mpsc::channel();
            thread::Builder::new()
                .name("petxcursor-settings-ipc-rx".into())
                .spawn(move || {
                    let stdin = io::stdin();
                    let mut reader = BufReader::new(stdin.lock());
                    loop {
                        match read_message::<_, MainToSettings>(&mut reader) {
                            Ok(Some(msg)) => {
                                let is_shutdown = matches!(msg, MainToSettings::Shutdown);
                                let _ = tx.send(msg);
                                ctx.request_repaint();
                                if is_shutdown {
                                    break;
                                }
                            }
                            Ok(None) => {
                                debug!("settings IPC stdin reached EOF; requesting graceful close");
                                let _ = tx.send(MainToSettings::Shutdown);
                                ctx.request_repaint();
                                break;
                            }
                            Err(err) => {
                                warn!(error = %err, "settings IPC stdin decode error");
                            }
                        }
                    }
                })
                .ok();
            Some(rx)
        } else {
            None
        };

        Self {
            enabled,
            rx,
            pending_config: None,
            pending_persist: false,
            last_sent: None,
            closing_sent: false,
        }
    }

    /// Creates an inert IPC bridge for standalone or unit-test use.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            rx: None,
            pending_config: None,
            pending_persist: false,
            last_sent: None,
            closing_sent: false,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Drains any pending messages from the resident main process.
    pub fn poll_incoming(&self) -> Vec<MainToSettings> {
        let Some(rx) = &self.rx else {
            return Vec::new();
        };
        let mut out = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            out.push(msg);
        }
        out
    }

    /// Queues an `AppConfig` update for throttled (50 ms) live transmission to the resident process.
    pub fn queue_config_sync(&mut self, config: AppConfig, persist: bool) {
        self.pending_config = Some(config);
        self.pending_persist |= persist;
    }

    /// Sends queued throttled config updates if the throttle interval has elapsed.
    /// Returns the flushed snapshot and whether it must be persisted to disk.
    pub fn flush_if_due(&mut self, force: bool) -> Option<(AppConfig, bool)> {
        let should_send = match (self.pending_config.as_ref(), self.last_sent) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(_), Some(last)) => force || last.elapsed() >= CONFIG_SYNC_THROTTLE,
        };
        if !should_send {
            return None;
        }
        let cfg = self.pending_config.take()?;
        let persist = std::mem::take(&mut self.pending_persist);
        self.last_sent = Some(Instant::now());
        self.send(&SettingsToMain::ApplyConfig {
            config: cfg.clone(),
            persist,
        });
        Some((cfg, persist))
    }

    /// Returns whether a throttled config update is still waiting to be flushed.
    pub fn has_pending_config(&self) -> bool {
        self.pending_config.is_some()
    }

    /// Immediately writes a typed `SettingsToMain` JSON-Line to stdout (when IPC mode is active).
    pub fn send(&mut self, msg: &SettingsToMain) {
        if !self.enabled {
            return;
        }
        if matches!(msg, SettingsToMain::Closing) {
            if self.closing_sent {
                return;
            }
            self.closing_sent = true;
        }
        let stdout = io::stdout();
        let mut handle = stdout.lock();
        if let Err(err) = write_message(&mut handle, msg) {
            warn!(error = %err, "failed to write settings IPC message to stdout");
        }
    }

    /// Flushes any pending config and emits `SettingsToMain::Closing` once on exit.
    pub fn send_closing(&mut self) -> Option<(AppConfig, bool)> {
        let flushed = self.flush_if_due(true);
        self.send(&SettingsToMain::Closing);
        flushed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_config_throttle_coalesces_and_forces_flush() {
        let mut bridge = SettingsIpcBridge::disabled();
        assert!(!bridge.has_pending_config());

        let c1 = AppConfig {
            scale: 1.25,
            ..Default::default()
        };
        bridge.queue_config_sync(c1, false);
        assert!(bridge.has_pending_config());

        // First flush sends immediately (no previous send timestamp).
        let (flushed1, persist1) = bridge.flush_if_due(false).expect("first flush");
        assert_eq!(flushed1.scale, 1.25);
        assert!(!persist1);
        assert!(!bridge.has_pending_config());

        // Rapid second update is throttled until interval elapses unless forced.
        let c2 = AppConfig {
            scale: 1.8,
            ..Default::default()
        };
        bridge.queue_config_sync(c2.clone(), false);
        bridge.queue_config_sync(c2.clone(), true);
        assert!(bridge.flush_if_due(false).is_none());
        let (flushed2, persist2) = bridge.flush_if_due(true).expect("forced flush");
        assert_eq!(flushed2.scale, 1.8);
        assert!(
            persist2,
            "persist=true must survive a later transient queue update"
        );
    }
}
